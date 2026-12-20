//! Every command against a fake API and storage in this process. The sign-in is kept in a file in a
//! temporary folder; the real Keychain is never touched.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Value, json};
use zuujis_api::client::{Error, Request, Response, Transport};
use zuujis_api::signin::ClientId;
use zuujis_cli::{FileStore, Session, World, run, serve};

/// Files by path, and every request made.
#[derive(Default)]
struct Cloud {
    files: BTreeMap<String, Vec<u8>>,
    seen: Vec<String>,
    refreshes: u32,
    pending_upload: Option<(String, BTreeMap<u32, Vec<u8>>)>,
    fail_part: Option<u32>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Cloud>>);

const PART: usize = 64 * 1024 * 1024;

fn item(path: &str, bytes: &[u8]) -> Value {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    json!({ "path": path, "name": name, "kind": "file", "size": bytes.len(),
        "modified": "2026-12-01T00:00:00Z", "version": format!("v{}", bytes.len()) })
}

fn step(method: &str, url: String) -> Value {
    json!({ "method": method, "url": url, "headers": {}, "expires_at": "2999-01-01T00:00:00Z" })
}

fn tokens(scope: &str, number: u32) -> Value {
    json!({ "access_token": format!("access-{number}"), "token_type": "Bearer", "expires_in": 3600,
        "refresh_token": format!("refresh-{number}"), "scope": scope })
}

fn param(url: &str, name: &str) -> String {
    let url = url::Url::parse(url).unwrap();
    url.query_pairs()
        .find(|(key, _)| key == name)
        .map_or_else(String::new, |(_, value)| value.into_owned())
}

fn error(code: &str) -> Value {
    json!({ "error": { "code": code, "message": "bad\u{1b}[31m thing" } })
}

impl Cloud {
    fn answer(&mut self, method: &str, url: &str, body: &[u8], range: Option<&String>) -> (u16, Vec<u8>) {
        let reply = |status: u16, value: Value| (status, value.to_string().into_bytes());
        if let Some(path) = url.strip_prefix("https://storage.example/file/") {
            if method == "PUT" {
                self.files.insert(path.to_owned(), body.to_vec());
                return (200, Vec::new());
            }
            let all = &self.files[path];
            let bytes = match range {
                Some(range) => {
                    let (from, to) = range.strip_prefix("bytes=").unwrap().split_once('-').unwrap();
                    all[from.parse().unwrap()..=to.parse().unwrap()].to_vec()
                }
                None => all.clone(),
            };
            return (200, bytes);
        }
        if let Some(number) = url.strip_prefix("https://storage.example/part/") {
            let number: u32 = number.parse().unwrap();
            if self.fail_part == Some(number) {
                self.fail_part = None;
                return (500, Vec::new());
            }
            self.pending_upload.as_mut().unwrap().1.insert(number, body.to_vec());
            return (200, Vec::new());
        }
        let path = url.strip_prefix("https://zuujis.com").unwrap();
        let (path, _) = path.split_once('?').unwrap_or((path, ""));
        let sent: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let at = sent["path"].as_str().unwrap_or("").to_owned();
        match (method, path.strip_prefix("/api/v1/storage/connections").unwrap_or(path)) {
            ("POST", "/oauth/token") => {
                self.refreshes += 1;
                let form = String::from_utf8_lossy(body);
                let scope = if form.contains("grant_type=refresh_token") {
                    "account:profile storage:read storage:write"
                } else {
                    "account:profile storage:read"
                };
                reply(200, tokens(scope, self.refreshes))
            }
            ("POST", "/oauth/device") => reply(200, json!({ "device_code": "dev", "user_code": "ABCD",
                "verification_uri": "https://zuujis.com/device", "expires_in": 600, "interval": 5 })),
            ("POST", "/oauth/revoke") => (200, Vec::new()),
            ("GET", "/api/v1/account") => reply(200, json!({ "name": "Sam\u{202e}", "username": "sam" })),
            ("GET", "") => reply(200, json!({ "connections": [
                { "id": "c1", "name": "Photos", "kind": "s3", "can": { "write": true, "upload_in_parts": true },
                    "folders": null } ] })),
            ("GET", "/c1/items") => {
                let folder = param(url, "folder");
                let mut items = BTreeMap::new();
                for (name, bytes) in &self.files {
                    let Some(rest) = name.strip_prefix(&folder) else { continue };
                    match rest.split_once('/') {
                        Some((first, _)) => {
                            let path = format!("{folder}{first}/");
                            items.insert(path.clone(), json!({ "path": path, "name": first, "kind": "folder" }));
                        }
                        None => {
                            items.insert(name.clone(), item(name, bytes));
                        }
                    }
                }
                reply(200, json!({ "items": items.into_values().collect::<Vec<_>>(), "cursor": null }))
            }
            ("GET", "/c1/item") => match self.files.get(&param(url, "path")) {
                Some(bytes) => reply(200, item(&param(url, "path"), bytes)),
                None => reply(404, error("not_found")),
            },
            ("POST", "/c1/download") => match self.files.get(&at) {
                Some(bytes) => reply(200, json!({ "item": item(&at, bytes),
                    "request": step("GET", format!("https://storage.example/file/{at}")) })),
                None => reply(404, error("not_found")),
            },
            ("POST", "/c1/upload") => {
                if self.files.contains_key(&at) && sent["replaces"].is_null() {
                    return reply(409, error("exists"));
                }
                reply(200, json!({ "request": step("PUT", format!("https://storage.example/file/{at}")) }))
            }
            ("POST", "/c1/uploads") => {
                self.pending_upload = Some((at, BTreeMap::new()));
                let parts = sent["size"].as_u64().unwrap().div_ceil(PART as u64);
                reply(200, json!({ "upload": "u1", "part_size": PART, "parts": parts, "expires_at": "2999-01-01T00:00:00Z" }))
            }
            ("GET", "/c1/uploads/u1") => {
                let (path, parts) = self.pending_upload.as_ref().unwrap();
                reply(200, json!({ "upload": "u1", "path": path, "size": 0, "part_size": PART, "parts": 2,
                    "received": parts.keys().collect::<Vec<_>>(), "expires_at": "2999-01-01T00:00:00Z" }))
            }
            ("POST", "/c1/uploads/u1/parts") => {
                let parts: Vec<Value> = sent["numbers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|number| {
                        let size = if number == 1 { PART } else { 100 * 1024 * 1024 + 1 - PART };
                        let url = format!("https://storage.example/part/{number}");
                        json!({ "number": number, "size": size, "request": step("PUT", url) })
                    })
                    .collect();
                reply(200, json!({ "parts": parts }))
            }
            ("POST", "/c1/uploads/u1/finish") => {
                let (path, parts) = self.pending_upload.take().unwrap();
                let whole: Vec<u8> = parts.into_values().flatten().collect();
                let answer = item(&path, &whole);
                self.files.insert(path, whole);
                reply(200, answer)
            }
            ("POST", "/c1/folders") => reply(201, json!({ "path": at, "name": "new", "kind": "folder" })),
            ("POST", "/c1/move") => {
                let bytes = self.files.remove(sent["from"].as_str().unwrap()).unwrap();
                self.files.insert(sent["to"].as_str().unwrap().to_owned(), bytes);
                reply(200, json!({ "moved": 1, "next": null }))
            }
            ("POST", "/c1/delete") => {
                self.files.remove(&at);
                reply(200, json!({ "deleted": 1, "next": null }))
            }
            _ => reply(404, error("not_found")),
        }
    }
}

impl Transport for Fake {
    async fn send(&self, request: Request<'_>) -> Result<Response, Error> {
        if request.is_signed_step() {
            assert!(!request.headers.contains_key("Authorization") && !request.headers.contains_key("authorization"));
        }
        let mut cloud = self.0.borrow_mut();
        cloud.seen.push(format!("{} {}", request.method, request.url));
        let (status, body) = cloud.answer(request.method, request.url, request.body, request.headers.get("range"));
        Ok(Response { status, retry_after: None, body })
    }
}

struct Rig {
    cloud: Fake,
    session: Session<Fake>,
    home: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn rig(name: &str) -> Rig {
    let home = std::env::temp_dir().join(format!("zuujis-cli-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("files")).unwrap();
    let dir = home.join("config");
    let cloud = Fake::default();
    let store = Box::new(FileStore(dir.join("sign-in.json")));
    let session = Session::new(cloud.clone(), store, dir, ClientId::ZuujisCli).unwrap();
    Rig { cloud, session, home }
}

/// Signs in the way a browser would: takes the address and comes back to the loopback port.
fn visit(address: &str) -> bool {
    let target = format!("/callback?code=the-code&state={}", param(address, "state"));
    let port = url::Url::parse(&param(address, "redirect_uri")).unwrap().port().unwrap();
    std::thread::spawn(move || {
        for target in ["/callback?code=x&state=wrong", &target] {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(stream, "GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
            stream.read_to_string(&mut String::new()).unwrap();
        }
    });
    true
}

impl Rig {
    fn run(&self, line: &str) -> (u8, Value) {
        let mut arguments: Vec<String> = line.split(' ').map(str::to_owned).collect();
        arguments.push("--json".into());
        let world = World { open: &visit, pause: &|_| {} };
        let (status, text, _) = run(&self.session, &arguments, &world);
        (status, serde_json::from_str(&text).unwrap())
    }

    fn file(&self, name: &str) -> String {
        self.home.join("files").join(name).display().to_string()
    }

    fn put(&self, path: &str, bytes: &[u8]) {
        self.cloud.0.borrow_mut().files.insert(path.into(), bytes.to_vec());
    }

    fn requests(&self) -> usize {
        self.cloud.0.borrow().seen.len()
    }
}

#[test]
fn signing_in_reads_only_until_write_is_asked_for() {
    let rig = rig("signin");
    assert_eq!(rig.run("files list").0, 3);
    assert_eq!(rig.run("status").1["signed_in"], false);
    let (status, answer) = rig.run("signin");
    assert_eq!((status, &answer["scopes"]), (0, &json!(["account:profile", "storage:read"])));
    let before = rig.requests();
    for line in ["files mkdir c1:x/", "files delete c1:a --delete", "files upload x c1:"] {
        assert_eq!(rig.run(line).1["error"]["code"], "need_write", "{line}");
    }
    assert_eq!(rig.requests(), before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = rig.home.join("config/sign-in.json");
        assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let (status, answer) = rig.run("signout");
    assert_eq!((status, &answer["was_signed_in"]), (0, &json!(true)));
    assert_eq!(rig.run("account").0, 3);
}

#[test]
fn a_device_code_signs_in_without_a_browser() {
    let rig = rig("device");
    assert_eq!(rig.run("signin --device --write storage").0, 0);
    assert!(rig.cloud.0.borrow().seen.iter().any(|line| line.ends_with("/oauth/device")));
}

#[test]
fn wrong_usage_changes_nothing() {
    let rig = rig("usage");
    rig.run("signin");
    let before = rig.requests();
    for line in ["files", "nothing", "files delete c1:a", "files move c1:a b", "status --delete", "signin --write all"] {
        assert_eq!(rig.run(line).0, 2, "{line}");
    }
    assert_eq!(rig.requests(), before);
    let (status, help) = rig.run("help");
    assert_eq!(status, 0);
    assert!(help["commands"].as_array().unwrap().len() > 10);
}

#[test]
fn files_are_listed_searched_moved_and_deleted() {
    let rig = rig("files");
    rig.run("signin --write storage");
    // The fake grants writing on refresh, as a sign-in that was allowed to write.
    let world = World { open: &visit, pause: &|_| {} };
    let store = rig.home.join("config/sign-in.json");
    let mut record: Value = serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
    record["expires"] = json!(0);
    std::fs::write(&store, record.to_string()).unwrap();
    rig.put("a/beach.jpg", b"sand");
    rig.put("notes.txt", b"hi");
    assert_eq!(rig.run("files list").1["connections"][0]["name"], "Photos");
    assert_eq!(rig.run("files list Photos").1["items"].as_array().unwrap().len(), 2);
    assert_eq!(rig.run("files search c1 BEACH").1["items"][0]["path"], "a/beach.jpg");
    assert_eq!(rig.run("files info c1:notes.txt").1["item"]["size"], 2);
    let (status, missing) = rig.run("files info c1:gone");
    assert_eq!(status, 5);
    assert_eq!(missing["error"]["message"], "bad[31m thing");
    assert_eq!(rig.run("files list c9:").0, 5);
    assert_eq!(rig.run("files info c1:../x").0, 2);
    assert_eq!(rig.run("files mkdir c1:new").0, 0);
    assert_eq!(rig.run("files rename c1:a/beach.jpg sea.jpg --move").1["to"], "a/sea.jpg");
    assert_eq!(rig.run("files move c1:a/sea.jpg sea.jpg --move").0, 0);
    assert_eq!(rig.run("files delete c1:sea.jpg --delete").1["deleted"], 1);
    let (_, plain, _) = run(&rig.session, &["account".to_owned()], &world);
    assert!(plain.contains("name: Sam\n"));
}

/// A sign-in that may write.
fn writer(name: &str) -> Rig {
    let rig = rig(name);
    let record = json!({ "refresh": "r", "access": "a", "expires": 0, "scopes": "storage:read storage:write" });
    std::fs::create_dir_all(rig.home.join("config")).unwrap();
    std::fs::write(rig.home.join("config/sign-in.json"), record.to_string()).unwrap();
    rig
}

#[test]
fn transfers_never_replace_unasked() {
    let rig = writer("transfer");
    std::fs::write(rig.file("one.txt"), b"first").unwrap();
    assert_eq!(rig.run(&format!("files upload {} c1:", rig.file("one.txt"))).0, 0);
    std::fs::write(rig.file("one.txt"), b"second!").unwrap();
    assert_eq!(rig.run(&format!("files upload {} c1:one.txt", rig.file("one.txt"))).0, 6);
    assert_eq!(rig.cloud.0.borrow().files["one.txt"], b"first");
    assert_eq!(rig.run(&format!("files upload {} c1:one.txt --replace", rig.file("one.txt"))).0, 0);
    assert_eq!(rig.cloud.0.borrow().files["one.txt"], b"second!");

    assert_eq!(rig.run(&format!("files download c1:one.txt {}", rig.file("one.txt"))).0, 6);
    assert_eq!(rig.run(&format!("files download c1:one.txt {}", rig.file("copy"))).0, 0);
    assert_eq!(std::fs::read(rig.file("copy")).unwrap(), b"second!");
    rig.put("empty", b"");
    assert_eq!(rig.run(&format!("files download c1:empty {}", rig.file(""))).0, 0);
    let big: Vec<u8> = (0..20_000_000u32).map(|n| (n % 251) as u8).collect();
    rig.put("big.bin", &big);
    assert_eq!(rig.run(&format!("files download c1:big.bin {}", rig.file(""))).0, 0);
    assert!(std::fs::read(rig.file("big.bin")).unwrap() == big);
    assert!(!std::fs::read_dir(rig.home.join("files"))
        .unwrap()
        .any(|entry| entry.unwrap().file_name().to_string_lossy().ends_with(".part")));
}

#[test]
fn a_large_upload_carries_on_where_it_stopped() {
    let rig = writer("parts");
    let size = 100 * 1024 * 1024 + 1;
    std::fs::File::create(rig.file("big")).unwrap().set_len(size).unwrap();
    rig.cloud.0.borrow_mut().fail_part = Some(2);
    let line = format!("files upload {} c1:big", rig.file("big"));
    assert_eq!(rig.run(&line).0, 7);
    let (status, answer) = rig.run(&line);
    assert_eq!((status, &answer["item"]["size"]), (0, &json!(size)));
    let cloud = rig.cloud.0.borrow();
    assert_eq!(cloud.seen.iter().filter(|line| line.ends_with("/part/1")).count(), 1);
    assert_eq!(cloud.seen.iter().filter(|line| line.ends_with("/uploads")).count(), 1);
}

fn talk(session: &Session<Fake>, folders: &[PathBuf], messages: &[Value]) -> Vec<Value> {
    let input: String = messages.iter().map(|message| format!("{message}\n")).collect();
    let mut output = Vec::new();
    serve(session, folders, &mut input.as_bytes(), &mut output).unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn call(name: &str, arguments: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } })
}

fn names(answer: &Value) -> Vec<&str> {
    answer["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect()
}

#[test]
fn mcp_offers_only_what_was_granted() {
    let rig = rig("mcp-read");
    rig.run("signin");
    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let hello = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } });
    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let answers = talk(&rig.session, &[], &[hello, note, list, call("files_delete", json!({ "at": "c1:a" }))]);
    assert_eq!(answers.len(), 3);
    assert_eq!(names(&answers[1]), ["status", "account", "files_list", "files_search", "files_info"]);
    assert_eq!(answers[2]["result"]["isError"], true);
}

#[test]
fn mcp_stays_inside_its_folders() {
    let rig = writer("mcp-folders");
    let files = rig.home.join("files");
    std::fs::write(rig.home.join("secret"), b"private").unwrap();
    std::fs::write(files.join("ok.txt"), b"fine").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(rig.home.join("secret"), files.join("link")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&rig.home, files.join("up")).unwrap();
    let mut messages = vec![json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })];
    let secret = rig.home.join("secret").display().to_string();
    let outside = [secret, rig.file("link"), rig.file("up/secret"), rig.file("../secret"), "ok.txt".into()];
    for local in &outside {
        messages.push(call("files_upload", json!({ "local": local, "at": "c1:x" })));
    }
    messages.push(call("files_upload", json!({ "local": rig.file("ok.txt"), "at": "c1:ok.txt" })));
    rig.put("theirs", b"data");
    messages.push(call("files_download", json!({ "at": "c1:theirs", "local": rig.file("up/planted") })));
    messages.push(call("files_download", json!({ "at": "c1:theirs", "local": rig.file("got") })));
    let answers = talk(&rig.session, std::slice::from_ref(&files), &messages);
    let tools = answers[0]["result"]["tools"].as_array().unwrap();
    let destructive: Vec<&str> = tools
        .iter()
        .filter(|tool| tool["annotations"]["destructiveHint"] == true)
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(destructive, ["files_replace", "files_move", "files_delete"]);
    for (answer, local) in answers[1..=outside.len()].iter().zip(&outside) {
        assert_eq!(answer["result"]["isError"], true, "{local}");
    }
    assert_eq!(answers[outside.len() + 1]["result"]["isError"], false);
    assert_eq!(answers[outside.len() + 2]["result"]["isError"], true);
    assert_eq!(answers[outside.len() + 3]["result"]["isError"], false);
    assert!(!Path::new(&rig.home.join("planted")).exists());
    assert!(!rig.cloud.0.borrow().files.contains_key("x"));
}
