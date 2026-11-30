use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result};

pub const KEYRING_SERVICE: &str = "clevergit";
pub const AI_API_KEY_ACCOUNT: &str = "ai/api_key";
pub const JIRA_API_TOKEN_ACCOUNT: &str = "jira/api_token";

pub fn ci_connector_account_key(idx: usize, name: &str) -> String {
    format!("ci_connector/{idx}/{}", name.trim())
}

static OS_KEYRING_CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();

fn os_keyring_cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    OS_KEYRING_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub trait SecretStore: Send + Sync {
    fn get_secret(&self, account: &str) -> Result<Option<String>>;
    fn set_secret(&self, account: &str, secret: &str) -> Result<()>;
    fn delete_secret(&self, account: &str) -> Result<()>;
}

/// Production OS Keyring backend (`keyring` 4.2 `v1`: Secret Service on Linux/BSD,
/// Keychain on macOS, Credential Manager on Windows) with in-process dirty-tracking
/// so unchanged secrets never trigger redundant DBus / Keychain writes on config save.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeyringStore;

impl SecretStore for OsKeyringStore {
    fn get_secret(&self, account: &str) -> Result<Option<String>> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, account)
            .with_context(|| format!("OS keyring unavailable for '{account}'"))?;
        match entry.get_password() {
            Ok(secret) => {
                if let Ok(mut cache) = os_keyring_cache().lock() {
                    cache.insert(account.to_string(), Some(secret.clone()));
                }
                Ok(Some(secret))
            }
            Err(keyring::Error::NoEntry) => {
                if let Ok(mut cache) = os_keyring_cache().lock() {
                    cache.insert(account.to_string(), None);
                }
                Ok(None)
            }
            Err(err) => Err(anyhow::anyhow!(
                "Failed to read secret '{account}' from OS keyring: {err}"
            )),
        }
    }

    fn set_secret(&self, account: &str, secret: &str) -> Result<()> {
        if let Ok(cache) = os_keyring_cache().lock()
            && let Some(Some(existing)) = cache.get(account)
            && existing == secret
        {
            return Ok(());
        }
        let entry = keyring::Entry::new(KEYRING_SERVICE, account)
            .with_context(|| format!("OS keyring unavailable for '{account}'"))?;
        entry
            .set_password(secret)
            .with_context(|| format!("Failed to store secret '{account}' in OS keyring"))?;
        if let Ok(mut cache) = os_keyring_cache().lock() {
            cache.insert(account.to_string(), Some(secret.to_string()));
        }
        Ok(())
    }

    fn delete_secret(&self, account: &str) -> Result<()> {
        if let Ok(cache) = os_keyring_cache().lock()
            && matches!(cache.get(account), Some(None))
        {
            return Ok(());
        }
        let entry = keyring::Entry::new(KEYRING_SERVICE, account)
            .with_context(|| format!("OS keyring unavailable for '{account}'"))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {
                if let Ok(mut cache) = os_keyring_cache().lock() {
                    cache.insert(account.to_string(), None);
                }
                Ok(())
            }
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
    fail_on_write_prefix: Mutex<Option<String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_fail_on_write(&self, fail: bool) {
        *self.fail_on_write.lock().unwrap() = fail;
    }

    pub fn set_fail_on_write_prefix(&self, prefix: Option<&str>) {
        *self.fail_on_write_prefix.lock().unwrap() = prefix.map(str::to_string);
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
        if let Some(ref prefix) = *self.fail_on_write_prefix.lock().unwrap()
            && account.starts_with(prefix.as_str())
        {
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
