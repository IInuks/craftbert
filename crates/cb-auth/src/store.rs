//! `accounts.json`: several accounts + the active one. Written atomically with mode 0600.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::account::Account;
use crate::auth::Authenticator;
use crate::error::{AuthError, Result};

pub const ACCOUNTS_FILE: &str = "accounts.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct AccountsFile {
    #[serde(default)]
    active: Option<Uuid>,
    #[serde(default)]
    accounts: Vec<Account>,
}

#[derive(Debug, Clone)]
pub struct AccountStore {
    path: PathBuf,
    data: AccountsFile,
}

impl AccountStore {
    /// Loads `<dir>/accounts.json` (missing file → empty store). Does not create anything.
    pub fn load(dir: impl AsRef<Path>) -> Result<Self> {
        let path = dir.as_ref().join(ACCOUNTS_FILE);
        let data = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AccountsFile::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(AccountStore { path, data })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes the file atomically (temp file 0600 + fsync + rename).
    pub fn save(&self) -> Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".{ACCOUNTS_FILE}.{}.tmp", std::process::id()));
        let json = serde_json::to_vec_pretty(&self.data)?;
        let res = (|| -> std::io::Result<()> {
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts.open(&tmp)?;
            #[cfg(unix)]
            {
                // In case the temp file already existed with other permissions.
                use std::os::unix::fs::PermissionsExt;
                f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            }
            f.write_all(&json)?;
            f.sync_all()?;
            std::fs::rename(&tmp, &self.path)?;
            if let Ok(d) = std::fs::File::open(dir) {
                let _ = d.sync_all();
            }
            Ok(())
        })();
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        Ok(res?)
    }

    pub fn accounts(&self) -> &[Account] {
        &self.data.accounts
    }

    pub fn get(&self, id: Uuid) -> Option<&Account> {
        self.data.accounts.iter().find(|a| a.id == id)
    }

    pub fn active(&self) -> Option<&Account> {
        self.data.active.and_then(|id| self.get(id))
    }

    pub fn active_id(&self) -> Option<Uuid> {
        self.active().map(|a| a.id)
    }

    pub fn set_active(&mut self, id: Uuid) -> Result<()> {
        if self.get(id).is_none() {
            return Err(AuthError::AccountNotFound(id.to_string()));
        }
        self.data.active = Some(id);
        Ok(())
    }

    /// Adds or replaces the account (same id). The first account becomes active.
    pub fn upsert(&mut self, account: Account) {
        let id = account.id;
        match self.data.accounts.iter_mut().find(|a| a.id == id) {
            Some(slot) => *slot = account,
            None => self.data.accounts.push(account),
        }
        if self.active().is_none() {
            self.data.active = Some(id);
        }
    }

    /// Removes the account; if it was active, the first remaining one becomes active.
    pub fn remove(&mut self, id: Uuid) -> Result<Account> {
        let pos = self
            .data
            .accounts
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| AuthError::AccountNotFound(id.to_string()))?;
        let acc = self.data.accounts.remove(pos);
        if self.data.active == Some(id) {
            self.data.active = self.data.accounts.first().map(|a| a.id);
        }
        Ok(acc)
    }

    /// Returns the account with a valid Minecraft token. Expired MSA accounts are refreshed,
    /// stored and the file is saved. Offline accounts are returned as they are.
    pub async fn ensure_fresh(&mut self, auth: &Authenticator, id: Uuid) -> Result<Account> {
        let acc = self.get(id).cloned().ok_or_else(|| AuthError::AccountNotFound(id.to_string()))?;
        if !acc.is_expired() {
            return Ok(acc);
        }
        let fresh = auth.refresh(&acc).await?;
        if fresh.id != id {
            // Should not happen (same Microsoft account → same profile); keep both safe.
            tracing::warn!("refresh returned another profile ({} → {})", id, fresh.id);
        }
        let was_active = self.data.active == Some(id);
        if fresh.id != id {
            let _ = self.remove(id);
        }
        self.upsert(fresh.clone());
        if was_active {
            self.data.active = Some(fresh.id);
        }
        self.save()?;
        Ok(fresh)
    }

    /// `ensure_fresh` for the active account.
    pub async fn ensure_active_fresh(&mut self, auth: &Authenticator) -> Result<Account> {
        let id = self.active_id().ok_or_else(|| AuthError::AccountNotFound("(kein aktives Konto)".into()))?;
        self.ensure_fresh(auth, id).await
    }
}
