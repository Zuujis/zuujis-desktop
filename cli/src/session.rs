//! The stored sign-in and the access token made from it.

use std::fs::{File, OpenOptions};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use zuujis_api::Secret;
use zuujis_api::client::{Client, PendingTokens, Transport};
use zuujis_api::signin::{ClientId, RevokeRequest, Scope, TokenRequest};

use crate::store::{Store, private_dir};
use crate::{Fail, wait};

/// An access token this close to its end is renewed first.
const MARGIN: u64 = 60;

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    refresh: Secret,
    access: Secret,
    expires: u64,
    scopes: String,
}

pub struct Session<T> {
    pub client: Client<T>,
    pub(crate) store: Box<dyn Store>,
    pub(crate) dir: PathBuf,
    pub(crate) id: ClientId,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

impl<T: Transport> Session<T> {
    pub fn new(transport: T, store: Box<dyn Store>, dir: PathBuf, id: ClientId) -> Result<Self, Fail> {
        let os = match std::env::consts::OS {
            "macos" => "macOS",
            other => other,
        };
        let client = Client::new(transport, "zuujis-cli", env!("CARGO_PKG_VERSION"), os, std::env::consts::ARCH)?;
        Ok(Self { client, store, dir, id })
    }

    /// Held while the stored sign-in is read and changed, so two processes cannot both rotate it.
    fn lock(&self) -> Result<File, Fail> {
        private_dir(&self.dir)?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.dir.join("lock"))?;
        file.lock()?;
        Ok(file)
    }

    fn record(&self) -> Result<Option<Record>, Fail> {
        Ok(self.store.load()?.and_then(|text| serde_json::from_str(&text).ok()))
    }

    fn save(&self, record: &Record) -> Result<(), Fail> {
        let text = serde_json::to_string(record).map_err(|_| Fail::new("failed", "Could not save the sign-in."))?;
        Ok(self.store.save(&text)?)
    }

    /// The granted scopes, or nothing when not signed in.
    pub fn scopes(&self) -> Result<Option<Vec<String>>, Fail> {
        Ok(self
            .record()?
            .map(|record| record.scopes.split_whitespace().map(str::to_owned).collect()))
    }

    pub fn can_write(&self) -> Result<bool, Fail> {
        let write = String::from(Scope::StorageWrite);
        Ok(self.scopes()?.is_some_and(|scopes| scopes.contains(&write)))
    }

    pub(crate) fn need_write(&self) -> Result<(), Fail> {
        if self.scopes()?.is_none() {
            return Err(signed_out());
        }
        if !self.can_write()? {
            return Err(Fail::new("need_write", "This sign-in can only read. Run: zuujis signin --write storage"));
        }
        Ok(())
    }

    /// Stores a new pair of tokens, the refresh token first.
    pub(crate) fn keep(&self, pending: &PendingTokens, scopes: &str) -> Result<(), Fail> {
        let tokens = pending.save(|refresh| {
            self.save(&Record {
                refresh: refresh.clone(),
                access: Secret::new(""),
                expires: 0,
                scopes: scopes.to_owned(),
            })
        })?;
        self.save(&Record {
            refresh: tokens.refresh_token.clone(),
            access: tokens.access_token.clone(),
            expires: now().saturating_add(tokens.expires_in),
            scopes: String::from(tokens.scope.clone()),
        })
    }

    pub(crate) fn access(&self) -> Result<Secret, Fail> {
        let _lock = self.lock()?;
        let record = self.record()?.ok_or_else(signed_out)?;
        if record.expires > now() + MARGIN && !record.access.expose().is_empty() {
            return Ok(record.access);
        }
        let request = TokenRequest::RefreshToken {
            client_id: self.id,
            refresh_token: record.refresh,
        };
        let pending = match wait(self.client.token(&request)) {
            Ok(pending) => pending,
            Err(error) => {
                let fail = Fail::from(error);
                if fail.code == "signed_out" {
                    self.store.clear()?;
                }
                return Err(fail);
            }
        };
        self.keep(&pending, &record.scopes)?;
        Ok(self.record()?.ok_or_else(signed_out)?.access)
    }

    /// Replaces any earlier sign-in with a new one.
    pub(crate) fn replace(&self, pending: &PendingTokens) -> Result<(), Fail> {
        let _lock = self.lock()?;
        if let Some(old) = self.record()? {
            // The new sign-in is good even if the old one cannot be ended now.
            let _ = wait(self.client.revoke(&RevokeRequest { token: old.refresh }));
        }
        self.keep(pending, "")
    }

    /// Ends the sign-in. It is kept when the server cannot be told, so it can be ended later.
    pub(crate) fn sign_out(&self) -> Result<bool, Fail> {
        let _lock = self.lock()?;
        let Some(record) = self.record()? else {
            return Ok(false);
        };
        wait(self.client.revoke(&RevokeRequest { token: record.refresh }))?;
        self.store.clear()?;
        Ok(true)
    }
}

pub(crate) fn signed_out() -> Fail {
    Fail::new("signed_out", "Not signed in. Run: zuujis signin")
}
