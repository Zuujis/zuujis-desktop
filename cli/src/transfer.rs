//! File contents, sent straight to and from the storage with signed steps. Nothing is replaced unless
//! asked, downloads resume, and large uploads resume.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path as Local, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zuujis_api::client::{Error, Transport};
use zuujis_api::storage::{Download, PartsRequest, Path, PathRequest, UploadRequest, Version};

use crate::remote::{self, item};
use crate::store::{private_write, remove};
use crate::{Fail, Session, wait};

/// The most held in memory for a download.
const CHUNK: u64 = 8 * 1024 * 1024;
/// Larger files go up in parts.
const SINGLE_MAX: u64 = 100 * 1024 * 1024;
/// The largest part held in memory.
const PART_MAX: u64 = 256 * 1024 * 1024;

fn short_hash(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    hash.finalize().iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

/// A name from storage that is safe to create in a folder on this computer.
pub(crate) fn local_name(path: &Path) -> Result<&str, Fail> {
    let name = path.as_str().rsplit('/').next().unwrap_or("");
    let windows = cfg!(windows) && (name.contains([':', '<', '>', '"', '|', '?', '*']) || name.ends_with(['.', ' ']));
    if matches!(name, "" | "." | "..") || name.contains(['\\', '/']) || name.chars().any(char::is_control) || windows {
        return Err(Fail::usage("That file's name cannot be used here; name the local file yourself."));
    }
    Ok(name)
}

fn taken() -> Fail {
    Fail::new("exists", "A local file with that name is already there. Nothing was replaced.")
}

/// Puts a finished file at its name without replacing anything, not even a link.
fn place_new(part: &Local, target: &Local) -> Result<(), Fail> {
    match fs::hard_link(part, target) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Err(taken()),
        // Some disks have no hard links.
        Err(_) => {
            let mut to = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(target)
                .map_err(|_| taken())?;
            std::io::copy(&mut File::open(part)?, &mut to)?;
            to.sync_all()?;
        }
    }
    Ok(remove(part)?)
}

fn sign<T: Transport>(session: &Session<T>, connection: &str, path: &Path) -> Result<Download, Fail> {
    let token = session.access()?;
    let request = PathRequest { path: path.clone() };
    Ok(wait(session.client.download(&token, connection, &request))?)
}

/// Saves a file to `local`, which is a new file's name or a folder to put it in.
pub(crate) fn download<T: Transport>(session: &Session<T>, at: &str, local: &Local) -> Result<Value, Fail> {
    let (connection, path) = remote::place(session, at)?;
    if path.is_folder() {
        return Err(Fail::usage("Only files can be downloaded."));
    }
    let target = if local.is_dir() {
        local.join(local_name(&path)?)
    } else {
        local.to_owned()
    };
    if fs::symlink_metadata(&target).is_ok() {
        return Err(taken());
    }
    let mut signed = sign(session, &connection, &path)?;
    let size = signed.item.size.ok_or_else(|| Fail::new("failed", "The file has no size."))?;
    let version = signed.item.version.clone();
    let mark = short_hash(&[&connection, path.as_str(), version.as_ref().map_or("", |version| &version.0)]);
    let folder = target.parent().filter(|parent| !parent.as_os_str().is_empty());
    let part = folder.unwrap_or_else(|| Local::new(".")).join(format!(".zuujis-{mark}.part"));
    let mut have = match fs::symlink_metadata(&part) {
        Ok(found) if found.is_file() && found.len() <= size => found.len(),
        Ok(found) if found.is_file() => {
            fs::remove_file(&part)?;
            0
        }
        Ok(_) => return Err(Fail::new("failed", "Something else has the unfinished download's name.")),
        Err(_) => 0,
    };
    let mut options = OpenOptions::new();
    options.append(true);
    if fs::symlink_metadata(&part).is_err() {
        options.create_new(true);
    }
    let mut file = options.open(&part)?;
    let mut signs = 0;
    while have < size || size == 0 {
        let length = (size - have).min(CHUNK);
        let range = (size > CHUNK || have > 0).then(|| format!("bytes={have}-{}", have + length - 1));
        match wait(session.client.signed(&signed.request, &[], range.as_deref(), length.max(1))) {
            Ok(bytes) if bytes.len() as u64 == length => {
                file.write_all(&bytes)?;
                have += length;
                signs = 0;
            }
            Ok(_) => return Err(Fail::new("storage_error", "The storage sent the wrong amount.")),
            Err(Error::Expired) if signs < 2 => {
                signs += 1;
                signed = sign(session, &connection, &path)?;
                if signed.item.version != version || signed.item.size != Some(size) {
                    return Err(Fail::new("changed", "The file changed while it was downloading. Run the command again."));
                }
            }
            Err(error) => return Err(error.into()),
        }
        if size == 0 {
            break;
        }
    }
    file.sync_all()?;
    drop(file);
    place_new(&part, &target)?;
    Ok(json!({ "saved": target.display().to_string(), "size": size }))
}

/// An unfinished large upload, so that running the command again carries on.
#[derive(Serialize, Deserialize)]
struct Unfinished {
    upload: String,
    size: u64,
    modified: u128,
    part_size: u64,
    parts: u32,
    replaces: Option<Version>,
}

fn stamp(file: &File) -> Result<(u64, u128), Fail> {
    let data = file.metadata()?;
    let modified = data.modified()?.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    Ok((data.len(), modified))
}

fn unchanged(file: &File, size: u64, modified: u128) -> Result<(), Fail> {
    if stamp(file)? != (size, modified) {
        return Err(Fail::new("changed", "The local file changed while it was uploading. Run the command again."));
    }
    Ok(())
}

/// Sends a local file to `at`, which is the new file's path or a folder ending in `/`.
/// A file already there is left alone unless `replace` is set.
pub(crate) fn upload<T: Transport>(session: &Session<T>, local: &Local, at: &str, replace: bool) -> Result<Value, Fail> {
    session.need_write()?;
    let (connection, mut path) = remote::place(session, at)?;
    let mut file = File::open(local).map_err(|_| Fail::new("not_found", "The local file could not be opened."))?;
    if !file.metadata()?.is_file() {
        return Err(Fail::usage("Only files can be uploaded, one at a time."));
    }
    if path.is_folder() {
        let name = local.file_name().and_then(|name| name.to_str());
        let name = name.ok_or_else(|| Fail::usage("That file name cannot be used in storage."))?;
        path = remote::path(&format!("{}{name}", path.as_str()))?;
    }
    let (size, modified) = stamp(&file)?;
    let replaces = if replace {
        match item(session, &connection, &path) {
            Ok(there) => there.version,
            Err(fail) if fail.code == "not_found" => None,
            Err(fail) => return Err(fail),
        }
    } else {
        None
    };
    if size <= SINGLE_MAX {
        let mut body = Vec::new();
        Read::by_ref(&mut file).take(size + 1).read_to_end(&mut body)?;
        unchanged(&file, size, modified)?;
        let request = UploadRequest {
            path: path.clone(),
            size,
            replaces,
        };
        let token = session.access()?;
        let step = wait(session.client.upload(&token, &connection, &request))?;
        wait(session.client.signed(&step.request, &body, None, 64 * 1024))?;
    } else {
        parts(session, &connection, &path, &mut file, (size, modified), replaces, local)?;
    }
    let there = item(session, &connection, &path)?;
    Ok(json!({ "connection": connection, "item": remote::json(&there)? }))
}

fn parts<T: Transport>(
    session: &Session<T>,
    connection: &str,
    path: &Path,
    file: &mut File,
    (size, modified): (u64, u128),
    replaces: Option<Version>,
    local: &Local,
) -> Result<(), Fail> {
    let whole: PathBuf = fs::canonicalize(local)?;
    let mark = short_hash(&[connection, path.as_str(), &whole.to_string_lossy()]);
    let note = session.dir.join("uploads").join(format!("{mark}.json"));
    let mut resumed = None;
    let saved = fs::read(&note).ok().and_then(|bytes| serde_json::from_slice::<Unfinished>(&bytes).ok());
    if let Some(saved) = saved.filter(|saved| (saved.size, saved.modified, &saved.replaces) == (size, modified, &replaces)) {
        let token = session.access()?;
        match wait(session.client.upload_status(&token, connection, &saved.upload)) {
            Ok(status) => resumed = Some((saved, status.received)),
            Err(Error::Api(404, ..)) => {}
            Err(error) => return Err(error.into()),
        }
    }
    let (upload, received) = match resumed {
        Some(found) => found,
        None => {
            let request = UploadRequest {
                path: path.clone(),
                size,
                replaces: replaces.clone(),
            };
            let token = session.access()?;
            let started = wait(session.client.start_upload(&token, connection, &request))?;
            let upload = Unfinished {
                upload: started.upload,
                size,
                modified,
                part_size: started.part_size,
                parts: started.parts,
                replaces,
            };
            let bytes = serde_json::to_vec(&upload).map_err(|_| Fail::new("failed", "Could not note the upload."))?;
            private_write(&note, &bytes)?;
            (upload, Vec::new())
        }
    };
    let fits = (1..=PART_MAX).contains(&upload.part_size) && u64::from(upload.parts) == size.div_ceil(upload.part_size);
    if !fits {
        return Err(Fail::new("failed", "The server's part sizes do not fit the file."));
    }
    let missing: Vec<u32> = (1..=upload.parts).filter(|number| !received.contains(number)).collect();
    // A few at a time: a signed step must be started within 5 minutes.
    for batch in missing.chunks(4) {
        let token = session.access()?;
        let request = PartsRequest { numbers: batch.to_vec() };
        let steps = wait(session.client.parts(&token, connection, &upload.upload, &request))?;
        for number in batch {
            let step = steps.parts.iter().find(|part| part.number == *number);
            let start = u64::from(number - 1) * upload.part_size;
            let length = upload.part_size.min(size - start);
            let step = step
                .filter(|step| step.size == length)
                .ok_or_else(|| Fail::new("failed", "The server did not sign the part asked for."))?;
            let mut body = vec![0; usize::try_from(length).map_err(|_| Fail::new("failed", "Part too large."))?];
            file.seek(SeekFrom::Start(start))?;
            file.read_exact(&mut body)?;
            match wait(session.client.signed(&step.request, &body, None, 64 * 1024)) {
                Ok(_) => {}
                Err(Error::Expired) => {
                    let again = PartsRequest { numbers: vec![*number] };
                    let token = session.access()?;
                    let fresh = wait(session.client.parts(&token, connection, &upload.upload, &again))?;
                    let fresh = fresh.parts.first().filter(|part| part.number == *number);
                    let fresh = fresh.ok_or_else(|| Fail::new("failed", "The server did not sign the part again."))?;
                    wait(session.client.signed(&fresh.request, &body, None, 64 * 1024))?;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    if let Err(fail) = unchanged(file, size, modified) {
        let token = session.access()?;
        // The parts no longer make one file.
        wait(session.client.abandon_upload(&token, connection, &upload.upload))?;
        remove(&note)?;
        return Err(fail);
    }
    let token = session.access()?;
    wait(session.client.finish_upload(&token, connection, &upload.upload))?;
    Ok(remove(&note)?)
}
