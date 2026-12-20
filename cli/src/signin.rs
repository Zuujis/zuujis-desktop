//! Signing in: through the system browser with a loopback return (PKCE), or with a device code.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::num::NonZeroU16;
use std::time::{Duration, Instant};

use zuujis_api::Secret;
use zuujis_api::client::{Error, Transport};
use zuujis_api::signin::{Callback, DeviceRequest, Pkce, Scope, Scopes, TokenRequest, parse_callback};

use crate::{Fail, Session, clean, wait};

const PATIENCE: Duration = Duration::from_secs(300);

pub(crate) fn scopes(write: bool) -> Scopes {
    let mut scopes = vec![Scope::AccountProfile, Scope::StorageRead];
    if write {
        scopes.push(Scope::StorageWrite);
    }
    Scopes(scopes)
}

/// The request line's target, such as `/callback?code=…`.
fn target(stream: &TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut reader = BufReader::new(stream.take(16 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let target = line.strip_prefix("GET ")?.split(' ').next()?.to_owned();
    // Read the rest of the request, so closing does not reset the connection.
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).ok()? <= 2 {
            return Some(target);
        }
    }
}

fn reply(mut stream: &TcpStream, status: &str, text: &str) {
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
    // The browser page is a courtesy; the sign-in does not depend on it.
    let _ = stream.write_all(answer.as_bytes());
}

fn listen(listener: &TcpListener, state: &Secret) -> Result<Secret, Fail> {
    listener.set_nonblocking(true)?;
    let until = Instant::now() + PATIENCE;
    while Instant::now() < until {
        let Ok((stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        stream.set_nonblocking(false)?;
        match target(&stream).map(|target| parse_callback(&target, state)) {
            Some(Ok(Callback::Code(code))) => {
                reply(&stream, "200 OK", "Signed in. You can close this window.");
                return Ok(code);
            }
            Some(Ok(Callback::Error(_))) => {
                reply(&stream, "200 OK", "Sign-in was not allowed. You can close this window.");
                return Err(Fail::new("forbidden", "Sign-in was not allowed."));
            }
            // Something else on this computer, or a stray request: keep waiting.
            _ => reply(&stream, "404 Not Found", "Not found."),
        }
    }
    Err(Fail::new("failed", "Nobody finished signing in within 5 minutes."))
}

/// `open` shows an address in the person's browser and says whether it could.
pub(crate) fn browser<T: Transport>(session: &Session<T>, write: bool, open: &dyn Fn(&str) -> bool) -> Result<(), Fail> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = NonZeroU16::new(listener.local_addr()?.port()).ok_or_else(|| Fail::new("failed", "No port."))?;
    let pkce = Pkce::generate().map_err(|_| Fail::new("failed", "No random numbers."))?;
    let request = pkce.authorize(session.id, port, scopes(write));
    let redirect_uri = request.redirect_uri.clone();
    let address = session.client.authorization_url(&request)?;
    if !open(address.expose()) {
        eprintln!("Open this address to sign in:\n{}", address.expose());
    }
    eprintln!("Waiting for you to sign in in the browser…");
    let code = listen(&listener, &pkce.state)?;
    let exchange = TokenRequest::AuthorizationCode {
        client_id: session.id,
        code,
        redirect_uri,
        code_verifier: pkce.verifier.clone(),
    };
    session.replace(&wait(session.client.token(&exchange))?)
}

pub(crate) fn device<T: Transport>(session: &Session<T>, write: bool, pause: &dyn Fn(Duration)) -> Result<(), Fail> {
    let request = DeviceRequest {
        client_id: session.id,
        scope: scopes(write),
    };
    let code = wait(session.client.device(&request))?;
    eprintln!("Go to {} and enter: {}", clean(&code.verification_uri), clean(code.user_code.expose()));
    let poll = TokenRequest::DeviceCode {
        client_id: session.id,
        device_code: code.device_code,
    };
    let mut interval = code.interval.clamp(1, 60);
    let mut waited = 0;
    while waited < code.expires_in.min(1800) {
        pause(Duration::from_secs(interval));
        waited += interval;
        match wait(session.client.token(&poll)) {
            Ok(pending) => return session.replace(&pending),
            Err(Error::OAuth(status, error, delay)) => match String::from(error.error.clone()).as_str() {
                "authorization_pending" => {}
                "slow_down" => interval += 5,
                "access_denied" => return Err(Fail::new("forbidden", "Sign-in was not allowed.")),
                "expired_token" => break,
                _ => return Err(Error::OAuth(status, error, delay).into()),
            },
            Err(error) => return Err(error.into()),
        }
    }
    Err(Fail::new("failed", "The code expired before it was used."))
}
