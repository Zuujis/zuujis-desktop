//! The browser sign-in handoff. The secret stays in the app until the code exchange.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use url::Url;

use crate::navigation::HOME;

pub fn token() -> io::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn valid_token(value: &str) -> bool {
    value.len() == 43
        && URL_SAFE_NO_PAD
            .decode(value)
            .is_ok_and(|bytes| bytes.len() == 32)
}

pub fn hub_origin(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("zuujis.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    SignIn,
    Open(&'static str),
}

pub fn panel_action(url: &Url, nonce: &str) -> Option<Action> {
    if !hub_origin(url) || url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    let (provided, action) = url.path().strip_prefix("/app-shell/")?.split_once('/')?;
    if provided != nonce {
        return None;
    }
    Some(match action {
        "signin" => Action::SignIn,
        "open/register" => Action::Open("https://zuujis.com/register"),
        "open/forgot-password" => Action::Open("https://zuujis.com/forgot-password"),
        "open/update-password" => Action::Open("https://zuujis.com/settings/update-password"),
        "open/browser-sessions" => Action::Open("https://zuujis.com/settings/browser-sessions"),
        "open/two-factor" => Action::Open("https://zuujis.com/settings/two-factor"),
        "open/passkeys" => Action::Open("https://zuujis.com/settings/passkeys"),
        "open/delete-account" => Action::Open("https://zuujis.com/settings/delete-account"),
        "open/admin" => Action::Open("https://zuujis.com/admin"),
        _ => return None,
    })
}

pub struct Attempt {
    listener: TcpListener,
    state: String,
    secret: String,
    port: u16,
    expires: Instant,
}

impl Attempt {
    pub fn bind() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        if port < 1024 {
            return Err(io::Error::other("expected an unprivileged port"));
        }
        Ok(Self {
            listener,
            port,
            state: token()?,
            secret: token()?,
            expires: Instant::now() + Duration::from_secs(300),
        })
    }

    pub fn address(&self) -> Url {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.secret.as_bytes()));
        let mut url = Url::parse(HOME).expect("hub URL");
        url.set_path("/app-sign-in");
        url.query_pairs_mut()
            .append_pair("challenge", &challenge)
            .append_pair("port", &self.port.to_string())
            .append_pair("state", &self.state);
        url
    }

    pub fn wait(self, cancelled: &AtomicBool) -> io::Result<Option<String>> {
        let end = self.expires;
        while Instant::now() < end && !cancelled.load(Ordering::Acquire) {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let deadline = end.min(Instant::now() + Duration::from_secs(2));
                    let code = receive(&mut stream, self.port, &self.state, deadline, cancelled);
                    let (status, message) = if code.is_some() {
                        ("200 OK", "Return to the Zuujis app.")
                    } else {
                        ("400 Bad Request", "Invalid callback.")
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{message}"
                    );
                    if stream
                        .set_write_timeout(Some(Duration::from_millis(100)))
                        .is_ok()
                    {
                        let _ = stream.write_all(reply.as_bytes());
                    }
                    if let Some(code) = code
                        && !cancelled.load(Ordering::Acquire)
                    {
                        return Ok(finish_script(&code, &self.secret));
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(20))
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }
}

fn receive(
    stream: &mut TcpStream,
    port: u16,
    state: &str,
    deadline: Instant,
    cancelled: &AtomicBool,
) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    let mut buf = [0; 8192];
    let mut used = 0;
    while used < buf.len() && !cancelled.load(Ordering::Acquire) {
        let left = deadline.checked_duration_since(Instant::now())?;
        stream
            .set_read_timeout(Some(left.min(Duration::from_millis(100))))
            .ok()?;
        let before = used;
        match stream.read(&mut buf[used..]) {
            Ok(0) => return None,
            Ok(n) => used += n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => return None,
        }
        if Instant::now() >= deadline {
            return None;
        }
        if buf[before.saturating_sub(3)..used]
            .windows(4)
            .any(|s| s == b"\r\n\r\n")
        {
            return callback(&buf[..used], port, state);
        }
    }
    None
}

fn callback(data: &[u8], port: u16, state: &str) -> Option<String> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut req = httparse::Request::new(&mut headers);
    if req.parse(data).ok()? != httparse::Status::Complete(data.len()) || req.method != Some("GET")
    {
        return None;
    }
    let mut hosts = req
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("host"));
    if hosts.next()?.value != format!("127.0.0.1:{port}").as_bytes() || hosts.next().is_some() {
        return None;
    }
    let query = req.path?.strip_prefix("/callback?")?;
    let mut code = None;
    let mut matched = false;
    for pair in query.split('&') {
        match pair.split_once('=')? {
            ("code", value) if code.is_none() && valid_token(value) => {
                code = Some(value.to_owned())
            }
            ("state", value) if !matched && state == value => matched = true,
            _ => return None,
        }
    }
    if matched { code } else { None }
}

pub fn finish_script(code: &str, secret: &str) -> Option<String> {
    if !valid_token(code) || !valid_token(secret) {
        return None;
    }
    Some(format!(
        r#"(() => {{
        if (location.origin !== "https://zuujis.com" || location.protocol !== "https:") return;
        const form = document.createElement("form");
        form.method = "post";
        form.action = "https://zuujis.com/app-sign-in/finish";
        form.target = "_self";
        for (const [name, value] of [["code", "{code}"], ["secret", "{secret}"]]) {{
            const field = document.createElement("input");
            field.type = "hidden";
            field.name = name;
            field.value = value;
            form.append(field);
        }}
        document.body.append(form);
        form.submit();
    }})();"#
    ))
}
