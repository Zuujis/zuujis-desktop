use std::path::Path;

use url::Url;
use zuujis_desktop::downloads::free_path;
use zuujis_desktop::navigation::{Decision, HOME, decide};

fn check(expected: Decision, addresses: &[&str]) {
    for address in addresses {
        let url = Url::parse(address).expect(address);
        assert_eq!(decide(&url), expected, "{address}");
    }
}

#[test]
fn our_sites_stay() {
    check(
        Decision::Stay,
        &[
            HOME,
            "https://ZUUJIS.com/login",
            "https://files.zuujis.com/desktop?path=a",
            "https://zuujis.com:443/",
            "https://challenges.cloudflare.com/turnstile/v0/x",
            "about:blank",
            "about:srcdoc",
            "blob:https://games.zuujis.com/1234",
        ],
    );
}

#[test]
fn look_alikes_and_other_sites_leave() {
    check(
        Decision::Browser,
        &[
            "https://zuujis.com.example.org/",
            "https://notzuujis.com/",
            "https://zuujis.com@example.org/",
            "https://example.org/?https://zuujis.com",
            "https://user@zuujis.com/",
            "https://zuujis.com:8443/",
            "https://zuujis.com./",
            "http://zuujis.com/",
            "https://cloudflare.com/",
            "mailto:someone@example.org",
        ],
    );
}

#[test]
fn other_schemes_are_blocked() {
    check(
        Decision::Block,
        &[
            "file:///etc/passwd",
            "data:text/html,hi",
            "javascript:alert(1)",
            "zuujis://open",
            "about:config",
            "blob:https://example.org/1234",
            "blob:null/1234",
        ],
    );
}

#[test]
fn downloads_do_not_replace_files() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let taken = free_path(folder, Path::new("/x/Cargo.toml")).expect("a path");
    assert_eq!(taken, folder.join("Cargo (1).toml"));
    let hidden = free_path(folder, Path::new(".profile")).expect("a path");
    assert_eq!(hidden, folder.join("profile"));
}

#[test]
fn sites_with_their_own_password_login_leave() {
    check(
        Decision::Browser,
        &[
            "https://host.zuujis.com/login",
            "https://wow.zuujis.com/login",
        ],
    );
}

#[test]
fn panel_actions_are_exact_and_allowlisted() {
    use zuujis_desktop::signin::{Action, panel_action};
    let action = |s| panel_action(&Url::parse(s).unwrap(), "expected");
    assert_eq!(
        action("https://zuujis.com/app-shell/expected/signin"),
        Some(Action::SignIn)
    );
    assert_eq!(
        action("https://zuujis.com/app-shell/expected/open/admin"),
        Some(Action::Open("https://zuujis.com/admin"))
    );
    for url in [
        "https://zuujis.com/app-shell/wrong/signin",
        "https://zuujis.com/app-shell/expected/open/admin/users",
        "https://zuujis.com/app-shell/expected/open/unknown",
        "https://zuujis.com/app-shell/expected/signin?extra",
        "https://wow.zuujis.com/app-shell/expected/signin",
    ] {
        assert_eq!(action(url), None);
    }
}

fn port_of(address: &Url) -> u16 {
    address
        .query_pairs()
        .find(|(key, _)| key == "port")
        .unwrap()
        .1
        .parse()
        .unwrap()
}

fn callback(port: u16, host: &str, state: &str, code: &str) -> String {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    write!(
        stream,
        "GET /callback?code={code}&state={state} HTTP/1.1\r\nHost: {host}\r\n\r\n"
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn callback_rejects_bad_requests_then_finishes() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};
    use std::sync::atomic::AtomicBool;
    use zuujis_desktop::signin::{Attempt, token};
    let attempt = Attempt::bind().unwrap();
    let addr = attempt.address();
    let port = port_of(&addr);
    let host = format!("127.0.0.1:{port}");
    let state = addr.query_pairs().find(|(k, _)| k == "state").unwrap().1;
    let code = token().unwrap();
    let worker =
        std::thread::spawn(move || attempt.wait(&AtomicBool::new(false)).unwrap().unwrap());
    assert!(callback(port, &host, "wrong", &code).starts_with("HTTP/1.1 400"));
    assert!(callback(port, "localhost", &state, &code).starts_with("HTTP/1.1 400"));
    assert!(callback(port, &host, &state, "invalid!").starts_with("HTTP/1.1 400"));
    assert!(callback(port, &host, &state, &code).contains("Return to the Zuujis app"));
    let script = worker.join().unwrap();
    assert!(script.contains(&code));
    let secret = script
        .split_once("[\"secret\", \"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(secret.as_bytes()));
    assert!(
        addr.query_pairs()
            .any(|(k, v)| k == "challenge" && v == challenge)
    );
    assert!(!addr.as_str().contains(secret));
}

#[test]
fn cancel_while_a_connection_is_incomplete() {
    use std::io::Write;
    use std::net::TcpStream;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use zuujis_desktop::signin::Attempt;
    let cancelled = AtomicBool::new(false);
    let attempt = Attempt::bind().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port_of(&attempt.address()))).unwrap();
    stream.write_all(b"GET /callback?").unwrap();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| attempt.wait(&cancelled));
        std::thread::sleep(Duration::from_millis(50));
        cancelled.store(true, Ordering::Release);
        assert!(worker.join().unwrap().unwrap().is_none());
    });
}

#[test]
fn finish_validates_both_form_values() {
    use zuujis_desktop::signin::{finish_script, token};
    let good = token().unwrap();
    for bad in ["", "abc", &"'".repeat(43), &format!("{}!", &good[..42])] {
        assert!(finish_script(&good, bad).is_none());
        assert!(finish_script(bad, &good).is_none());
    }
    assert!(
        finish_script(&good, &good)
            .unwrap()
            .contains("location.origin !== \"https://zuujis.com\"")
    );
}

mod now_playing {
    use zuujis_desktop::nowplaying::{command, file, read};

    #[test]
    fn keeps_only_the_known_apps_and_fields() {
        let playing = read(
            r#"{"radio":{"title":"Jazz\u0007 FM","subtitle":5,"loading":true},"player":{"title":""},"other":{"title":"x"}}"#,
        );
        assert_eq!(playing.len(), 1);
        let radio = &playing["radio"];
        assert_eq!(radio.title, "Jazz FM");
        assert_eq!(radio.subtitle, "");
        assert!(radio.playing);
        assert!(file(&playing, 7).contains(r#""at":7"#));
    }

    #[test]
    fn cuts_long_text_and_refuses_huge_or_odd_answers() {
        let long = "a".repeat(500);
        let playing = read(&format!(r#"{{"player":{{"title":"{long}"}}}}"#));
        assert_eq!(playing["player"].title.len(), 200);
        let huge = "a".repeat(9000);
        assert!(read(&format!(r#"{{"player":{{"title":"{huge}"}}}}"#)).is_empty());
        for odd in ["null", "", "[1]", "\"radio\""] {
            assert!(read(odd).is_empty());
        }
    }

    #[test]
    fn accepts_only_fresh_known_button_presses() {
        let press = |app: &str, action: &str| format!(r#"{{"app":"{app}","action":"{action}","at":100}}"#);
        let found = command(&press("player", "next"), 105).expect("a fresh press");
        assert_eq!((found.app, found.action), ("player", "next"));
        assert!(command(&press("player", "next"), 111).is_none());
        assert!(command(&press("player", "delete"), 100).is_none());
        assert!(command(&press("\");alert(1);(\"", "next"), 100).is_none());
        assert!(command("not json", 100).is_none());
    }
}
