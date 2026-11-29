use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{Context, Result};

pub const KEYRING_SERVICE: &str = "clevergit";
pub const AI_API_KEY_ACCOUNT: &str = "ai/api_key";

pub trait SecretStore: Send + Sync {
    fn get_secret(&self, account: &str) -> Result<Option<String>>;
    fn set_secret(&self, account: &str, secret: &str) -> Result<()>;
    fn delete_secret(&self, account: &str) -> Result<()>;
}

/// Production OS Keyring backend (`keyring` 4.2 `v1`: Secret Service on Linux/BSD,
/// Keychain on macOS, Credential Manager on Windows).
#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeyringStore;

impl SecretStore for OsKeyringStore {
    fn get_secret(&self, account: &str) -> Result<Option<String>> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, account)
            .with_context(|| format!("OS keyring unavailable for '{account}'"))?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(anyhow::anyhow!(
                "Failed to read secret '{account}' from OS keyring: {err}"
            )),
        }
    }

    fn set_secret(&self, account: &str, secret: &str) -> Result<()> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, account)
            .with_context(|| format!("OS keyring unavailable for '{account}'"))?;
        entry
            .set_password(secret)
            .with_context(|| format!("Failed to store secret '{account}' in OS keyring"))
    }

    fn delete_secret(&self, account: &str) -> Result<()> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, account)
            .with_context(|| format!("OS keyring unavailable for '{account}'"))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(anyhow::anyhow!(
                "Failed to delete secret '{account}' from OS keyring: {err}"
            )),
        }
    }
}

/// Thread-safe in-memory secret store for tests (never touches OS keyring or DBus).
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    secrets: Mutex<HashMap<String, String>>,
    fail_on_write: Mutex<bool>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_fail_on_write(&self, fail: bool) {
        *self.fail_on_write.lock().unwrap() = fail;
    }

    pub fn len(&self) -> usize {
        self.secrets.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.secrets.lock().unwrap().is_empty()
    }
}

impl SecretStore for MemorySecretStore {
    fn get_secret(&self, account: &str) -> Result<Option<String>> {
        Ok(self.secrets.lock().unwrap().get(account).cloned())
    }

    fn set_secret(&self, account: &str, secret: &str) -> Result<()> {
        if *self.fail_on_write.lock().unwrap() {
            anyhow::bail!("Simulated keyring write failure for '{account}'");
        }
        self.secrets
            .lock()
            .unwrap()
            .insert(account.to_string(), secret.to_string());
        Ok(())
    }

    fn delete_secret(&self, account: &str) -> Result<()> {
        self.secrets.lock().unwrap().remove(account);
        Ok(())
    }
}
