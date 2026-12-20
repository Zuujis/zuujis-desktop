//! Where the sign-in is kept: the Mac Keychain, else a file only the person can read.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub trait Store {
    fn load(&self) -> io::Result<Option<String>>;
    fn save(&self, record: &str) -> io::Result<()>;
    fn clear(&self) -> io::Result<()>;
}

/// The folder for the lock, the fallback sign-in file and unfinished uploads.
pub fn config_dir() -> Option<PathBuf> {
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    if cfg!(target_os = "windows") {
        return Some(variable("APPDATA")?.join("Zuujis"));
    }
    if cfg!(target_os = "macos") {
        return Some(variable("HOME")?.join("Library/Application Support/com.zuujis.cli"));
    }
    variable("XDG_CONFIG_HOME")
        .or_else(|| Some(variable("HOME")?.join(".config")))
        .map(|base| base.join("zuujis"))
}

pub fn private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a file only the person can read, replacing it in one step.
pub fn private_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        private_dir(parent)?;
    }
    let part = path.with_extension(format!("{}.part", std::process::id()));
    let _ = fs::remove_file(&part);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&part)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&part, path)
}

pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub struct FileStore(pub PathBuf);

impl Store for FileStore {
    fn load(&self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.0) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn save(&self, record: &str) -> io::Result<()> {
        private_write(&self.0, record.as_bytes())
    }

    fn clear(&self) -> io::Result<()> {
        remove(&self.0)
    }
}

/// The Keychain, with the file for a Mac whose Keychain cannot be used, such as one reached over SSH.
#[cfg(target_os = "macos")]
struct Keychain {
    service: &'static str,
    file: FileStore,
}

#[cfg(target_os = "macos")]
impl Store for Keychain {
    fn load(&self) -> io::Result<Option<String>> {
        // The file only exists when the Keychain refused the last save, so it is the newer one.
        if let Some(record) = self.file.load()? {
            return Ok(Some(record));
        }
        match security_framework::passwords::get_generic_password(self.service, "sign-in") {
            Ok(bytes) => Ok(String::from_utf8(bytes).ok()),
            // errSecItemNotFound
            Err(error) if error.code() == -25300 => Ok(None),
            Err(_) => Err(io::Error::other("the Keychain could not be read")),
        }
    }

    fn save(&self, record: &str) -> io::Result<()> {
        if security_framework::passwords::set_generic_password(self.service, "sign-in", record.as_bytes()).is_ok() {
            return self.file.clear();
        }
        eprintln!("zuujis: the Keychain could not be used; the sign-in is kept in a file only you can read");
        self.file.save(record)
    }

    fn clear(&self) -> io::Result<()> {
        let removed = security_framework::passwords::delete_generic_password(self.service, "sign-in");
        self.file.clear()?;
        match removed {
            Err(error) if error.code() != -25300 => Err(io::Error::other("the Keychain item could not be removed")),
            _ => Ok(()),
        }
    }
}

/// The store this system uses. `service` names the Keychain item.
pub fn system_store(service: &'static str, dir: &Path) -> Box<dyn Store> {
    let file = FileStore(dir.join("sign-in.json"));
    #[cfg(target_os = "macos")]
    {
        Box::new(Keychain { service, file })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = service;
        Box::new(file)
    }
}
