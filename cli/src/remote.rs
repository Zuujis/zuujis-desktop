//! What can be done with storage, short of moving file contents (`transfer`).
//!
//! A place in storage is written `connection:path`, where the connection is its id or its name.

use serde_json::{Value, json};
use zuujis_api::client::Transport;
use zuujis_api::storage::{Connection, DeleteRequest, Item, ItemKind, ListRequest, MoveRequest, Path, PathRequest};

use crate::{Fail, Session, wait};

/// The most items a search looks at, and the most it reports.
const SCANNED: usize = 5000;
const FOUND: usize = 500;
/// The most pages or batches one command asks for, so a server cannot keep it going for ever.
const ROUNDS: usize = 10_000;

pub(crate) fn json<T: serde::Serialize>(value: &T) -> Result<Value, Fail> {
    serde_json::to_value(value).map_err(|_| Fail::new("failed", "Could not write the answer."))
}

pub(crate) fn path(text: &str) -> Result<Path, Fail> {
    Path::try_from(text.to_owned()).map_err(|_| Fail::usage("That is not a storage path."))
}

pub(crate) fn connections<T: Transport>(session: &Session<T>) -> Result<Vec<Connection>, Fail> {
    let token = session.access()?;
    Ok(wait(session.client.connections(&token))?.connections)
}

/// The connection's id and the path, from `connection:path`.
pub(crate) fn place<T: Transport>(session: &Session<T>, text: &str) -> Result<(String, Path), Fail> {
    let (wanted, rest) = text.split_once(':').unwrap_or((text, ""));
    let path = path(rest)?;
    let all = connections(session)?;
    if let Some(found) = all.iter().find(|one| one.id == wanted) {
        return Ok((found.id.clone(), path));
    }
    let mut named = all.iter().filter(|one| one.name == wanted);
    match (named.next(), named.next()) {
        (Some(found), None) => Ok((found.id.clone(), path)),
        (Some(_), Some(_)) => Err(Fail::usage("Two storages have that name; use the id.")),
        _ => Err(Fail::new("not_found", "No storage with that id or name.")),
    }
}

pub(crate) fn item<T: Transport>(session: &Session<T>, connection: &str, path: &Path) -> Result<Item, Fail> {
    let token = session.access()?;
    let query = PathRequest { path: path.clone() };
    Ok(wait(session.client.item(&token, connection, &query))?)
}

/// Every item directly inside a folder.
fn folder<T: Transport>(session: &Session<T>, connection: &str, path: &Path, most: usize) -> Result<Vec<Item>, Fail> {
    if !path.is_folder() {
        return Err(Fail::usage("A folder's path ends in /."));
    }
    let mut items = Vec::new();
    let mut cursor = None;
    for _ in 0..ROUNDS {
        let token = session.access()?;
        let query = ListRequest {
            folder: Some(path.clone()),
            cursor,
            limit: Some(1000),
        };
        let page = wait(session.client.items(&token, connection, &query))?;
        items.extend(page.items);
        cursor = page.cursor;
        if cursor.is_none() || items.len() >= most {
            break;
        }
    }
    Ok(items)
}

pub(crate) fn list<T: Transport>(session: &Session<T>, at: Option<&str>) -> Result<Value, Fail> {
    let Some(at) = at else {
        return Ok(json!({ "connections": json(&connections(session)?)? }));
    };
    let (connection, path) = place(session, at)?;
    let items = folder(session, &connection, &path, SCANNED)?;
    let truncated = items.len() >= SCANNED;
    Ok(json!({ "connection": connection, "folder": path.as_str(), "items": json(&items)?, "truncated": truncated }))
}

/// Looks through a folder and what is inside it for names holding `text`, ignoring case.
pub(crate) fn search<T: Transport>(session: &Session<T>, at: &str, text: &str) -> Result<Value, Fail> {
    let (connection, start) = place(session, at)?;
    let wanted = text.to_lowercase();
    let mut folders = vec![start];
    let mut found = Vec::new();
    let mut scanned = 0;
    let mut truncated = false;
    while let Some(next) = folders.pop() {
        if scanned >= SCANNED || found.len() >= FOUND {
            truncated = true;
            break;
        }
        for item in folder(session, &connection, &next, SCANNED - scanned)? {
            scanned += 1;
            // Only folders inside the one asked about, so a wrong answer cannot lead in circles.
            if item.kind == ItemKind::Folder && item.path.is_folder() && item.path.as_str().len() > next.as_str().len() {
                folders.push(item.path.clone());
            }
            if item.name.to_lowercase().contains(&wanted) && found.len() < FOUND {
                found.push(item);
            }
        }
    }
    Ok(json!({ "connection": connection, "items": json(&found)?, "truncated": truncated }))
}

pub(crate) fn info<T: Transport>(session: &Session<T>, at: &str) -> Result<Value, Fail> {
    let (connection, path) = place(session, at)?;
    Ok(json!({ "connection": connection, "item": json(&item(session, &connection, &path)?)? }))
}

pub(crate) fn mkdir<T: Transport>(session: &Session<T>, at: &str) -> Result<Value, Fail> {
    session.need_write()?;
    let (connection, mut path) = place(session, at)?;
    if !path.is_folder() {
        path = self::path(&format!("{}/", path.as_str()))?;
    }
    let token = session.access()?;
    let made = wait(session.client.folder(&token, &connection, &PathRequest { path }))?;
    Ok(json!({ "connection": connection, "item": json(&made)? }))
}

/// Moves a file or folder to a new path in the same storage. Nothing is replaced.
pub(crate) fn move_item<T: Transport>(session: &Session<T>, at: &str, to: &str) -> Result<Value, Fail> {
    session.need_write()?;
    let (connection, from) = place(session, at)?;
    let to = path(to)?;
    let version = if from.is_folder() {
        None
    } else {
        item(session, &connection, &from)?.version
    };
    let mut request = MoveRequest {
        from,
        to,
        version,
        next: None,
    };
    let mut moved: u64 = 0;
    for _ in 0..ROUNDS {
        let token = session.access()?;
        let answer = wait(session.client.move_item(&token, &connection, &request))?;
        moved += u64::from(answer.moved);
        request.next = answer.next;
        if request.next.is_none() {
            break;
        }
    }
    Ok(json!({ "connection": connection, "moved": moved, "to": request.to.as_str(), "complete": request.next.is_none() }))
}

pub(crate) fn rename<T: Transport>(session: &Session<T>, at: &str, name: &str) -> Result<Value, Fail> {
    if name.contains('/') || name.is_empty() {
        return Err(Fail::usage("A new name has no /. To put it elsewhere, use move."));
    }
    let (_, from) = place(session, at)?;
    let bare = from.as_str().trim_end_matches('/');
    let parent = bare.rfind('/').map_or("", |end| &bare[..=end]);
    let slash = if from.is_folder() { "/" } else { "" };
    move_item(session, at, &format!("{parent}{name}{slash}"))
}

pub(crate) fn delete<T: Transport>(session: &Session<T>, at: &str, recursive: bool) -> Result<Value, Fail> {
    session.need_write()?;
    let (connection, path) = place(session, at)?;
    let version = if path.is_folder() {
        None
    } else {
        item(session, &connection, &path)?.version
    };
    let mut request = DeleteRequest {
        path,
        version,
        recursive: recursive.then_some(true),
        next: None,
    };
    let mut deleted: u64 = 0;
    for _ in 0..ROUNDS {
        let token = session.access()?;
        let answer = wait(session.client.delete(&token, &connection, &request))?;
        deleted += u64::from(answer.deleted);
        request.next = answer.next;
        if request.next.is_none() {
            break;
        }
    }
    Ok(json!({ "connection": connection, "deleted": deleted, "complete": request.next.is_none() }))
}
